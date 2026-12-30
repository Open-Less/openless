import json
import tempfile
import unittest
import builtins
from pathlib import Path

from prepare_corpus import prepare
from train_streaming_olzhng1 import count_pass, mixed_texts, source_rows


class CorpusTests(unittest.TestCase):
    def test_hf_rows_fallback_refuses_shard_limit_without_pyarrow(self):
        from unittest.mock import patch

        real_import = builtins.__import__

        def without_pyarrow(name, *args, **kwargs):
            if name == 'pyarrow.parquet':
                raise ImportError('simulated missing pyarrow')
            return real_import(name, *args, **kwargs)

        with patch('builtins.__import__', side_effect=without_pyarrow), \
                patch('train_streaming_olzhng1.urllib.request.urlopen') as urlopen:
            urlopen.return_value.__enter__.return_value.read.return_value = json.dumps({
                'parquet_files': [{'config': 'default', 'split': 'train', 'url': 'https://example.invalid/a'}]
            }).encode()
            with tempfile.TemporaryDirectory() as tmp:
                with self.assertRaisesRegex(RuntimeError, 'requires pyarrow'):
                    list(source_rows('hf:fixture', tmp, 1))

    def test_preserves_declared_heldout_splits(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / 'source.jsonl'
            source.write_text(json.dumps({
                'text': 'hello', 'source': 'test', 'license': 'CC0-1.0', 'split': 'test'
            }), encoding='utf8')
            prepare([source], root / 'prepared')
            row = json.loads((root / 'prepared' / 'test.jsonl').read_text(encoding='utf8'))
            self.assertEqual(row['split'], 'test')
            with self.assertRaisesRegex(ValueError, 'no training records'):
                list(source_rows('local:' + str(root / 'prepared' / 'test.jsonl'), tmp, 0))

    def test_conflicting_duplicate_splits_fail_independent_of_order(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for index, splits in enumerate((('train', 'test'), ('test', 'train'))):
                source = root / f'source-{index}.jsonl'
                source.write_text('\n'.join(json.dumps({
                    'text': 'conflicted document', 'source': 'fixture',
                    'license': 'CC0-1.0', 'split': split,
                }) for split in splits), encoding='utf8')
                with self.assertRaisesRegex(ValueError, 'conflicting splits'):
                    prepare([source], root / f'prepared-{index}')


        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / 'source.jsonl'
            rows = [
                {'text': '同一\u200b文档 内容', 'source': 'a', 'license': 'CC0-1.0'},
                {'text': '同一文档 内容', 'source': 'b', 'license': 'CC0-1.0'},
            ]
            source.write_text('\n'.join(json.dumps(row, ensure_ascii=False) for row in rows), encoding='utf8')
            result = prepare([source], root / 'prepared')
            self.assertEqual(result['accepted'], 1)
            self.assertEqual(result['duplicates'], 1)

    def test_deduplicate_and_stable_split(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / 'source.jsonl'
            rows = [
                {'text': f'这是第{i}条独立文档', 'source': 'test', 'license': 'CC0-1.0'}
                for i in range(300)
            ]
            source.write_text('\n'.join(json.dumps(row) for row in rows + rows[:10]), encoding='utf8')
            first = prepare([source], root / 'first')
            second = prepare([source], root / 'second')
            self.assertEqual(first, second)
            self.assertEqual(first['duplicates'], 10)
            self.assertEqual(first['accepted'], 300)
            self.assertGreater(first['test'], 0)
            seen = set()
            for split in ('train', 'validation', 'test'):
                first_bytes = (root / 'first' / (split + '.jsonl')).read_bytes()
                second_bytes = (root / 'second' / (split + '.jsonl')).read_bytes()
                self.assertEqual(first_bytes, second_bytes)
                for line in first_bytes.splitlines():
                    digest = json.loads(line)['document_sha256']
                    self.assertNotIn(digest, seen)
                    seen.add(digest)

    def test_training_limits_and_empty_input_fail_clearly(self):
        with self.assertRaisesRegex(ValueError, 'n-gram limit exceeded'):
            count_pass(iter(['你好世界']), 3, set(), max_ngrams=1)
        with self.assertRaisesRegex(ValueError, 'training corpus is empty'):
            count_pass(iter([]), 3, set(), max_ngrams=100)

        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / 'corpus.jsonl'
            source.write_text('\n'.join(json.dumps({
                'text': split, 'source': 'test-fixture', 'license': 'CC0-1.0', 'split': split
            }) for split in ('train', 'test', 'validation')), encoding='utf8')
            self.assertEqual(list(source_rows('local:' + str(source), tmp, 0)), ['train'])
            self.assertEqual(
                list(mixed_texts(['local:' + str(source)], tmp, 0, 2)),
                list(mixed_texts(['local:' + str(source)], tmp, 0, 2)),
            )


if __name__ == '__main__':
    unittest.main()
