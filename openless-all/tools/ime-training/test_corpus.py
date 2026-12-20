import json
import tempfile
import unittest
from pathlib import Path
from prepare_corpus import prepare
from train_streaming_olzhng1 import source_rows, mixed_texts, count_model


class CorpusTests(unittest.TestCase):
    def test_deduplicate_and_stable_split(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / 'source.jsonl'
            rows = [dict(text=f'这是第{i}条独立文档', source='test', license='CC0-1.0') for i in range(300)]
            source.write_text('\n'.join(json.dumps(r) for r in rows + rows[:10]), encoding='utf8')
            first = prepare([source], root / 'first')
            second = prepare([source], root / 'second')
            self.assertEqual(first, second)
            self.assertEqual(first['duplicates'], 10)
            self.assertEqual(first['accepted'], 300)
            self.assertGreater(first['test'], 0)
            seen = set()
            for split in ('train', 'validation', 'test'):
                a = (root / 'first' / (split + '.jsonl')).read_bytes()
                self.assertEqual(a, (root / 'second' / (split + '.jsonl')).read_bytes())
                for line in a.splitlines():
                    digest = json.loads(line)['document_sha256']
                    self.assertNotIn(digest, seen)
                    seen.add(digest)

    def test_training_excludes_heldout(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / 'corpus.jsonl'
            source.write_text('\n'.join(json.dumps(dict(text=split, split=split))
                                        for split in ('train', 'test', 'validation')), encoding='utf8')
            self.assertEqual(list(source_rows('local:' + str(source), tmp, 0)), ['train'])
            self.assertEqual(list(mixed_texts(['local:' + str(source)], tmp, 0, 2)),
                             list(mixed_texts(['local:' + str(source)], tmp, 0, 2)))

    def test_word_counter_has_no_undefined_replay(self):
        pairs, counts = count_model(iter(['你好你好']), 3, 'word', 1)
        self.assertIn('你好', pairs)
        self.assertIsNone(counts)


if __name__ == '__main__':
    unittest.main()
