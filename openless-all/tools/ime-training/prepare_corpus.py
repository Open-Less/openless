#!/usr/bin/env python3
"""Normalize licensed JSONL, deduplicate documents, and produce stable splits."""
import argparse
import hashlib
import json
import sqlite3
import tempfile
import unicodedata
from pathlib import Path


def clean(text):
    return ''.join(char for char in text if char.isprintable() and char not in '\u200b\ufeff').strip()


def prepare(inputs, output):
    output = Path(output)
    output.mkdir(parents=True, exist_ok=True)
    stats = dict(accepted=0, duplicates=0, train=0, validation=0, test=0)
    licenses = set()
    sources = set()
    with tempfile.TemporaryDirectory(dir=output) as temporary:
        database = sqlite3.connect(str(Path(temporary) / 'seen.sqlite'))
        database.execute('CREATE TABLE seen (digest TEXT PRIMARY KEY, split TEXT NOT NULL)')
        streams = {name: (Path(temporary) / (name + '.jsonl')).open('w', encoding='utf8')
                   for name in ('train', 'validation', 'test')}
        try:
            for source in inputs:
                with open(source, encoding='utf8') as records:
                    for number, line in enumerate(records, 1):
                        if not line.strip():
                            continue
                        row = json.loads(line)
                        if not isinstance(row, dict) or not all(
                            isinstance(row.get(key), str) and row[key].strip()
                            for key in ('text', 'source', 'license')
                        ):
                            raise ValueError(f'{source}:{number}: text/source/license required')
                        text = clean(' '.join(unicodedata.normalize('NFC', row['text']).split()))
                        if not text:
                            continue
                        licenses.add(row['license'])
                        sources.add(row['source'])
                        digest = hashlib.sha256(text.encode('utf8')).hexdigest()
                        declared_split = row.get('split')
                        if declared_split is not None and declared_split not in {'train', 'validation', 'test'}:
                            raise ValueError(f'{source}:{number}: unsupported declared split')
                        inserted = database.execute('INSERT OR IGNORE INTO seen VALUES (?, ?)', (digest, declared_split or ''))
                        if inserted.rowcount == 0:
                            previous = database.execute('SELECT split FROM seen WHERE digest = ?', (digest,)).fetchone()[0]
                            if declared_split is not None and previous not in ('', declared_split):
                                raise ValueError(f'{source}:{number}: duplicate document has conflicting splits')
                            if previous == '' and declared_split is not None:
                                database.execute('UPDATE seen SET split = ? WHERE digest = ?', (declared_split, digest))
                            stats['duplicates'] += 1
                            continue
                        if declared_split is not None:
                            split = declared_split
                        else:
                            bucket = int(digest[:8], 16) % 100
                            split = 'test' if bucket < 5 else 'validation' if bucket < 10 else 'train'
                        database.execute('UPDATE seen SET split = ? WHERE digest = ?', (split, digest))
                        record = dict(row, text=text, document_sha256=digest, split=split)
                        streams[split].write(json.dumps(record, ensure_ascii=False) + '\n')
                        stats['accepted'] += 1
                        stats[split] += 1
            for stream in streams.values():
                stream.close()
            for split in streams:
                (Path(temporary) / (split + '.jsonl')).replace(output / (split + '.jsonl'))
        finally:
            for stream in streams.values():
                stream.close()
            database.close()
    (output / 'manifest.json').write_text(json.dumps({
        'version': 1,
        'normalization': 'NFC, training-cleaner character removal, and whitespace',
        'split': 'preserve validated declared split; otherwise SHA256 normalized document modulo 100, test<5, validation<10',
        'sources': sorted(sources), 'licenses': sorted(licenses), 'license_reviewed': False,
        'counts': stats,
    }, ensure_ascii=False, indent=2) + '\n', encoding='utf8')
    return stats


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--input', action='append', required=True)
    parser.add_argument('--out-dir', required=True)
    args = parser.parse_args()
    print(json.dumps(prepare(args.input, args.out_dir), ensure_ascii=False))
