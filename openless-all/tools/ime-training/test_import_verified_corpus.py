import json
from pathlib import Path
import tempfile
import unittest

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
