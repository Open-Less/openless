#!/usr/bin/env python3
"""Normalize licensed JSONL, deduplicate documents, and produce stable splits."""
import argparse
import hashlib
import json
import sqlite3
import tempfile
import unicodedata
from pathlib import Path


def prepare(inputs, output):
    output = Path(output)
    output.mkdir(parents=True, exist_ok=True)
    stats = dict(accepted=0, duplicates=0, train=0, validation=0, test=0)
    with tempfile.TemporaryDirectory(dir=output) as temporary:
        database = sqlite3.connect(str(Path(temporary) / 'seen.sqlite'))
        database.execute('CREATE TABLE seen (digest TEXT PRIMARY KEY)')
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
                        text = ' '.join(unicodedata.normalize('NFC', row['text']).split())
                        digest = hashlib.sha256(text.encode('utf8')).hexdigest()
                        inserted = database.execute('INSERT OR IGNORE INTO seen VALUES (?)', (digest,))
                        if inserted.rowcount == 0:
                            stats['duplicates'] += 1
                            continue
                        bucket = int(digest[:8], 16) % 100
                        split = 'test' if bucket < 5 else 'validation' if bucket < 10 else 'train'
                        record = dict(row, text=text, document_sha256=digest, split=split)
                        streams[split].write(json.dumps(record, ensure_ascii=False) + '\n')
                        stats['accepted'] += 1
                        stats[split] += 1
            for stream in streams.values():
                stream.close()
            for split in streams:
                (Path(temporary) / (split + '.jsonl')).replace(output / (split + '.jsonl'))
            (output / 'manifest.json').write_text(json.dumps({
                'version': 1, 'normalization': 'NFC and whitespace',
                'split': 'SHA256 normalized document modulo 100, test<5, validation<10',
                'counts': stats,
            }, indent=2) + '\n', encoding='utf8')
        finally:
            for stream in streams.values():
                stream.close()
            database.close()
    return stats


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--input', action='append', required=True)
    parser.add_argument('--out-dir', required=True)
    args = parser.parse_args()
    print(json.dumps(prepare(args.input, args.out_dir), ensure_ascii=False))
