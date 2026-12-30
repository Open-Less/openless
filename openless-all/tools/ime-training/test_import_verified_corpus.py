import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from import_verified_corpus import import_corpus, sha256
from train_streaming_olzhng1 import write_manifest


class ImportVerifiedCorpusTests(unittest.TestCase):
    def fixture(self, root):
        files = []
        for split in ('train', 'validation', 'test'):
            path = root / f'{split}.jsonl'
            path.write_text(json.dumps(dict(text=f' 文档 {split}  ', source='fixture',
                                            license='claim only', split=split)) + '\n')
            files.append(dict(path=path.name, split=split, sha256=sha256(path), records=1))
        manifest = root / 'source.json'
        manifest.write_text(json.dumps(dict(files=files, license_reviewed=True,
                                           LICENSE_TEXT='missing')))
        return manifest

    def test_reproducible_frozen_splits_and_untrusted_license_claim(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            manifest = self.fixture(root)
            first = import_corpus(manifest, sha256(manifest), root / 'a')
            second = import_corpus(manifest, sha256(manifest), root / 'b')
            self.assertEqual(first, second)
            self.assertFalse(first['release_ready'])
            self.assertFalse(first['license_reviewed'])
            self.assertEqual(first['source_manifest_claims']['LICENSE_TEXT'], 'missing')
            for entry in first['files']:
                self.assertEqual(sha256(root / 'a' / entry['path']), entry['sha256'])
                row = json.loads((root / 'a' / entry['path']).read_text())
                self.assertEqual(row['split'], entry['split'])
                self.assertEqual(row['license'], 'claim only')
            model = root / 'model'
            model.mkdir()
            path = write_manifest(['local:' + str(root / 'a' / 'train.jsonl')], model, {}, 100)
            result = json.loads(path.read_text())
            self.assertEqual(result['license_review_claim'], 'unreviewed')
            self.assertEqual(result['sources'][0]['sha256'], first['files'][1]['sha256'])

    def test_manifest_replacement_after_read_uses_verified_bytes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            manifest = self.fixture(root)
            original = json.loads(manifest.read_text())
            digest = sha256(manifest)
            read_bytes = Path.read_bytes
            reads = []

            def replace_after_read(path):
                data = read_bytes(path)
                if path == manifest:
                    reads.append(path)
                    replacement = root / 'replacement.json'
                    replacement.write_text('{"files": []}')
                    replacement.replace(manifest)
                return data

            with patch.object(Path, 'read_bytes', replace_after_read):
                result = import_corpus(manifest, digest, root / 'out')
            self.assertEqual(reads, [manifest])
            self.assertEqual(result['source_manifest_claims'], original)
            self.assertEqual(result['input_manifest_sha256'], digest)
            self.assertEqual(json.loads(manifest.read_text()), {'files': []})

    def test_paths_outside_manifest_directory_fail(self):
        for kind in ('absolute', 'parent', 'parent_inside', 'symlink_file', 'symlink_directory'):
            with self.subTest(kind=kind), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                inputs = root / 'inputs'
                inputs.mkdir()
                manifest = self.fixture(inputs)
                outside = root / 'outside.jsonl'
                outside.write_bytes((inputs / 'train.jsonl').read_bytes())
                data = json.loads(manifest.read_text())
                if kind == 'absolute':
                    path = str(outside)
                elif kind == 'parent':
                    path = '../outside.jsonl'
                elif kind == 'parent_inside':
                    path = '../inputs/train.jsonl'
                elif kind == 'symlink_file':
                    (inputs / 'link.jsonl').symlink_to(outside)
                    path = 'link.jsonl'
                else:
                    (inputs / 'link').symlink_to(root, target_is_directory=True)
                    path = 'link/outside.jsonl'
                data['files'][0]['path'] = path
                manifest.write_text(json.dumps(data))
                with self.assertRaisesRegex(ValueError, 'input path'):
                    import_corpus(manifest, sha256(manifest), root / 'out')
                self.assertFalse((root / 'out').exists())

    def test_same_split_duplicates_preserved_and_counted_across_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            manifest = self.fixture(root)
            data = json.loads(manifest.read_text())
            train = root / 'train.jsonl'
            row = json.loads(train.read_text())
            duplicate = dict(row, text='文档   train', source='second claim')
            train.write_text(json.dumps(row) + '\n' + json.dumps(duplicate) + '\n')
            data['files'][0].update(records=2, sha256=sha256(train))
            nested = root / 'nested'
            nested.mkdir()
            extra = nested / 'extra.jsonl'
            extra.write_text(json.dumps(duplicate) + '\n')
            data['files'].append(dict(path='nested/extra.jsonl', split='train',
                                      records=1, sha256=sha256(extra)))
            manifest.write_text(json.dumps(data))
            result = import_corpus(manifest, sha256(manifest), root / 'out')
            persisted = json.loads((root / 'out' / 'manifest.json').read_text())
            self.assertEqual(result, persisted)
            for entry in persisted['files']:
                rows = [json.loads(line) for line in
                        (root / 'out' / entry['path']).read_text().splitlines()]
                expected_count = 3 if entry['split'] == 'train' else 1
                self.assertEqual(len(rows), expected_count)
                self.assertEqual(entry['records'], expected_count)
                self.assertEqual(entry['unique_documents'], 1)
                self.assertEqual(entry['duplicate_records'], expected_count - 1)
                self.assertEqual(len({row['document_sha256'] for row in rows}), 1)
                self.assertTrue(all(row['split'] == entry['split'] for row in rows))
                self.assertEqual(sha256(root / 'out' / entry['path']), entry['sha256'])
                if entry['split'] == 'train':
                    self.assertEqual([row['source'] for row in rows],
                                     ['fixture', 'second claim', 'second claim'])

    def test_manifest_file_count_and_split_tampering_fail(self):
        for failure in ('manifest', 'file', 'count', 'split', 'overlap'):
            with self.subTest(failure=failure), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                path = self.fixture(root)
                data = json.loads(path.read_text())
                if failure == 'count':
                    data['files'][0]['records'] = 2
                if failure in ('split', 'overlap'):
                    source = root / 'train.jsonl'
                    row = json.loads(source.read_text())
                    if failure == 'split':
                        row['split'] = 'test'
                    else:
                        row['text'] = '文档 test'
                    source.write_text(json.dumps(row) + '\n')
                    data['files'][0]['sha256'] = sha256(source)
                path.write_text(json.dumps(data))
                digest = sha256(path)
                if failure == 'manifest':
                    digest = '0' * 64
                if failure == 'file':
                    (root / 'train.jsonl').write_text('{}\n')
                with self.assertRaises(ValueError):
                    import_corpus(path, digest, root / 'out')
                self.assertFalse((root / 'out').exists())


if __name__ == '__main__':
    unittest.main()
