#!/usr/bin/env python3
"""Import local, hash-pinned split manifests without granting license approval."""
import argparse
import hashlib
import json
from pathlib import Path
import sqlite3
import tempfile
import unicodedata

from prepare_corpus import clean


def sha256(path):
    digest = hashlib.sha256()
    with Path(path).open('rb') as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b''):
            digest.update(block)
    return digest.hexdigest()


def import_corpus(manifest_path, expected_sha256, output):
    manifest_path = Path(manifest_path).resolve()
    manifest_bytes = manifest_path.read_bytes()
    if hashlib.sha256(manifest_bytes).hexdigest() != expected_sha256:
        raise ValueError('manifest SHA256 mismatch')
    manifest = json.loads(manifest_bytes.decode('utf8'))
    entries = manifest['files']
    splits = {'train', 'validation', 'test'}
    if not entries or {entry['split'] for entry in entries} != splits:
        raise ValueError('manifest must declare train/validation/test files')
    output = Path(output)
    if output.exists():
        raise ValueError('output must not exist')
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as temporary:
        root = Path(temporary)
        database = sqlite3.connect(root / 'seen.sqlite')
        database.execute('CREATE TABLE seen (digest TEXT PRIMARY KEY, split TEXT)')
        inputs = []
        counts = dict.fromkeys(sorted(splits), 0)
        duplicate_records = dict.fromkeys(sorted(splits), 0)
        try:
            for entry in entries:
                split = entry['split']
                relative_path = Path(entry['path'])
                if relative_path.is_absolute() or '..' in relative_path.parts:
                    raise ValueError('input path must stay within manifest directory')
                source = (manifest_path.parent / relative_path).resolve()
                if not source.is_relative_to(manifest_path.parent):
                    raise ValueError('input path escapes manifest directory')
                before = sha256(source)
                if before != entry['sha256']:
                    raise ValueError(f'file SHA256 mismatch: {source}')
                count = 0
                with source.open(encoding='utf8') as stream, (root / f'{split}.jsonl').open('a', encoding='utf8') as target:
                    for line in stream:
                        row = json.loads(line)
                        if not all(isinstance(row.get(key), str) and row[key].strip()
                                   for key in ('text', 'source', 'license')):
                            raise ValueError('text/source/license required')
                        declared = row.get('split', split)
                        if declared == 'val':
                            declared = 'validation'
                        if declared != split:
                            raise ValueError('row split disagrees with manifest')
                        text = clean(' '.join(unicodedata.normalize('NFC', row['text']).split()))
                        if not text:
                            raise ValueError('empty normalized document')
                        digest = hashlib.sha256(text.encode('utf8')).hexdigest()
                        previous = database.execute('SELECT split FROM seen WHERE digest=?', (digest,)).fetchone()
                        if previous and previous[0] != split:
                            raise ValueError('normalized document crosses splits')
                        if previous:
                            duplicate_records[split] += 1
                        database.execute('INSERT OR IGNORE INTO seen VALUES (?, ?)', (digest, split))
                        target.write(json.dumps(dict(row, text=text, split=split, document_sha256=digest), ensure_ascii=False, sort_keys=True) + '\n')
                        count += 1
                if type(entry['records']) is not int or count != entry['records']:
                    raise ValueError('record count mismatch')
                if sha256(source) != before:
                    raise ValueError('source changed during import')
                inputs.append(dict(entry, resolved_path=str(source)))
                counts[split] += count
        finally:
            database.close()
        if not all(counts.values()):
            raise ValueError('empty split')
        result = {
            'version': 1, 'release_ready': False, 'license_reviewed': False,
            'input_manifest': str(manifest_path), 'input_manifest_sha256': expected_sha256,
            'source_manifest_claims': manifest, 'inputs': inputs,
            'normalization': 'NFC, whitespace collapse, prepare_corpus.clean; preserve rows and declared split',
            'split': 'frozen source manifest; val alias becomes validation; no resampling',
            'files': [{'path': f'{split}.jsonl', 'split': split, 'records': counts[split],
                       'duplicate_records': duplicate_records[split],
                       'unique_documents': counts[split] - duplicate_records[split],
                       'sha256': sha256(root / f'{split}.jsonl')} for split in sorted(splits)],
        }
        (root / 'manifest.json').write_text(json.dumps(result, ensure_ascii=False, sort_keys=True, indent=2) + '\n', encoding='utf8')
        database_path = root / 'seen.sqlite'
        database_path.unlink()
        root.rename(output)
    return result


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--manifest', required=True)
    parser.add_argument('--manifest-sha256', required=True)
    parser.add_argument('--out-dir', required=True)
    args = parser.parse_args()
    import_corpus(args.manifest, args.manifest_sha256, args.out_dir)
