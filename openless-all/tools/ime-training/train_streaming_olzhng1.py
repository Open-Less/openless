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

MAX_NGRAMS = 500_000
MAX_WORD_PAIRS = 1_000_000
MAX_SOURCE_BYTES = 512 * 1024 * 1024


def clean(text):
    return ''.join(c for c in text if c.isprintable() and c not in '\u200b\ufeff').strip()


def fetch(url, target):
    request = urllib.request.Request(url, headers={'User-Agent': 'OpenLess-ime-training/1.0'})
    with urllib.request.urlopen(request, timeout=90) as response, open(target, 'wb') as out:
        total = 0
        while True:
            block = response.read(1024 * 1024)
            if not block:
                break
            total += len(block)
            if total > MAX_SOURCE_BYTES:
                raise ValueError(f'shard exceeds size limit ({MAX_SOURCE_BYTES} bytes)')
            out.write(block)


def source_rows(spec, temp_dir, limit_shards):
    if spec.startswith('local:'):
        path = Path(spec[6:])
        paths = sorted(path.glob('*.jsonl')) if path.is_dir() else [path]
        if not paths:
            raise ValueError(f'no local corpus files matched {path}')
        rows = 0
        for item in paths:
            with item.open(encoding='utf8') as records:
                for number, line in enumerate(records, 1):
                    if not line.strip():
                        continue
                    try:
                        row = json.loads(line)
                    except json.JSONDecodeError as error:
                        raise ValueError(f'{item}:{number}: invalid JSONL: {error}') from error
                    if not isinstance(row, dict):
                        raise ValueError(f'{item}:{number}: JSONL record must be an object')
                    split = row.get('split', 'train')
                    if split != 'train':
                        continue
                    if not all(isinstance(row.get(key), str) and row[key].strip()
                               for key in ('source', 'license')):
                        raise ValueError(f'{item}:{number}: source and license provenance required')
                    text = row.get('text')
                    if isinstance(text, str) and clean(text):
                        rows += 1
                        yield clean(text)
        if not rows:
            raise ValueError(f'no training records in {path}')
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
        if limit_shards:
            raise RuntimeError('HF --shard-limit requires pyarrow to preserve the selected parquet shard range')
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
                    yield clean(str(value))
            offset += len(page)
        return
    shard_dir = Path(temp_dir) / ('hf-' + hashlib.sha256(f'{dataset}/{config}/{split}/{field}'.encode()).hexdigest()[:16])
    shard_dir.mkdir(parents=True, exist_ok=True)
    for index, url in enumerate(files[:limit_shards] if limit_shards else files):
        path = shard_dir / f'shard-{index}.parquet'
        try:
            fetch(url, path)
            parquet = pq.ParquetFile(path)
            for batch in parquet.iter_batches(batch_size=512, columns=[field]):
                for value in batch.column(0).to_pylist():
                    if value:
                        yield clean(str(value))
        finally:
            path.unlink(missing_ok=True)


def mixed_texts(sources, temp_dir, shard_limit, sample_mod):
    iterators = [iter(source_rows(source, Path(temp_dir) / f'source-{index}', shard_limit))
                 for index, source in enumerate(sources)]
    alive = list(range(len(iterators)))
    while alive:
        next_alive = []
        for index in alive:
            try:
                text = next(iterators[index])
            except StopIteration:
                continue
            digest = int.from_bytes(hashlib.sha256(text.encode('utf8')).digest()[:8], 'big')
            if text and (sample_mod <= 1 or digest % sample_mod == 0):
                yield text
            next_alive.append(index)
        alive = next_alive


def count_pass(rows, order, vocab, max_ngrams=MAX_NGRAMS):
    if max_ngrams <= 0:
        raise ValueError('max_ngrams must be positive')
    counts = [collections.Counter() for _ in range(order)]
    unique = 0
    observed = 0
    for text in rows:
        observed += 1
        history = ('<s>',)
        for token in tokenize(text, vocab):
            sequence = history + (token,)
            for n in range(1, min(order, len(sequence)) + 1):
                gram = sequence[-n:]
                if gram not in counts[n - 1]:
                    unique += 1
                    if unique > max_ngrams:
                        raise ValueError(f'n-gram limit exceeded ({max_ngrams}); split the corpus or explicitly raise --max-ngrams')
                counts[n - 1][gram] += 1
            history = sequence[1-order:] if order > 1 else ()
    if observed == 0:
        raise ValueError('training corpus is empty')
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
                raise ValueError('token or history too large for OLLM1 record')
            output.write(bytes([len(history)]) + history + bytes([len(token)]) + token + struct.pack('<f', score))


def train(sources, out_dir, temp_dir, order, shard_limit, vocab_min, max_ngrams):
    def rows():
        return mixed_texts(sources, temp_dir, shard_limit, 1)
    pairs = collections.Counter()
    for text in rows():
        for index in range(len(text) - 1):
            pair = text[index:index + 2]
            if len(pair) == 2 and all('\u3400' <= char <= '\u9fff' for char in pair):
                if pair not in pairs and len(pairs) >= MAX_WORD_PAIRS:
                    raise ValueError(f'word-pair limit exceeded ({MAX_WORD_PAIRS})')
                pairs[pair] += 1
    pair_vocab = {pair for pair, count in pairs.items() if count >= vocab_min}
    for name, vocab in [('char', set()), ('word', pair_vocab)]:
        counts = count_pass(rows(), order, vocab, max_ngrams)
        raw = Path(temp_dir) / f'{name}.ollm1'
        packed = Path(out_dir) / f'{name}-3gram.olzhng1'
        to_ollm(raw, counts)
        export(str(raw), str(packed))
        raw.unlink(missing_ok=True)
        print(f'{packed} bytes={packed.stat().st_size} ngrams={[len(level) for level in counts]}')


def write_manifest(sources, out_dir, evaluation, max_ngrams):
    out_dir = Path(out_dir)
    source_metadata = []
    for source in sources:
        metadata = {'spec': source}
        if source.startswith('local:'):
            path = Path(source[6:])
            candidate = path / 'manifest.json' if path.is_dir() else path.parent / 'manifest.json'
            if candidate.exists():
                metadata['manifest'] = str(candidate.resolve())
                metadata['manifest_sha256'] = hashlib.sha256(candidate.read_bytes()).hexdigest()
                metadata['manifest_data'] = json.loads(candidate.read_text(encoding='utf8'))
            else:
                metadata['manifest_missing'] = True
        else:
            metadata['license_review_required'] = True
        source_metadata.append(metadata)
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
        'max_ngrams': max_ngrams, 'sources': source_metadata,
        'evaluation': evaluation, 'artifacts': artifacts,
        'release_ready': False,
        'license_review_claim': 'reviewed' if bool(source_metadata) and all(
            item.get('manifest_data', {}).get('license_reviewed') is True
            and bool(item.get('manifest_data', {}).get('licenses'))
            and not item.get('license_review_required')
            and not item.get('manifest_missing')
            for item in source_metadata
        ) else 'unreviewed',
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
    parser.add_argument('--max-ngrams', type=int, default=MAX_NGRAMS)
    parser.add_argument('--eval-corpus')
    parser.add_argument('--old-model')
    args = parser.parse_args()
    out = Path(args.out_dir)
    out.mkdir(parents=True, exist_ok=True)
    scratch = Path(args.scratch) if args.scratch else out / '.tmp'
    scratch.mkdir(parents=True, exist_ok=True)
    train(args.source, out, scratch, 3, args.shard_limit, args.vocab_min, args.max_ngrams)
    evaluation = None
    if args.eval_corpus:
        def eval_rows():
            yield from __import__('train_char_ngram').texts(args.eval_corpus)
        denominator = sum(len(row) for row in eval_rows())
        if denominator == 0:
            raise ValueError('evaluation corpus is empty; no quality claim can be produced')
        evaluation = {'corpus': str(Path(args.eval_corpus).resolve()), 'fixed_denominator_characters': denominator}
        model = load_model(str(out / 'char-3gram.olzhng1'))
        evaluation['new'] = evaluate(model, eval_rows())
        if args.old_model:
            old = load_model(args.old_model)
            evaluation['old'] = evaluate(old, eval_rows())
            evaluation['delta'] = {key: evaluation['new'][key] - evaluation['old'][key] for key in ('top1', 'top5', 'top10', 'mrr')}
        (out / 'evaluation.json').write_text(json.dumps(evaluation, ensure_ascii=False, indent=2) + '\n', encoding='utf8')
    manifest = write_manifest(args.source, out, evaluation, args.max_ngrams)
    print(f'model manifest: {manifest}')
    try:
        scratch.rmdir()
    except OSError:
        pass


if __name__ == '__main__':
    main()
