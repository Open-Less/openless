"""Offline compiler contract tests; no upstream downloads or generated files."""
import runpy
import struct
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path

compiler = runpy.run_path(str(Path(__file__).with_name('ime-native.py')))
compile_cjk = compiler['compile_cjk']


class OptionalPacks(unittest.TestCase):
    def test_compile_and_deduplicate(self):
        sources = {
            'mixed_tech': '# Rime table\nUSB接口\tUSBjiekou\nUSB接口\tusbjiekou\nT恤\ttxu\n',
            'ext': '---\nname: ext\n...\n没问题\tmei wen ti\t8\n没问题\tmei  wen ti\t3\n',
        }
        main = compiler['main']
        with tempfile.TemporaryDirectory() as out, patch.dict(
                main.__globals__, fetch=sources.__getitem__), patch(
                'sys.argv', ['ime-native.py', out, 'mixed_tech', 'ext']):
            main()
            mixed = (Path(out) / 'mixed_tech.olx').read_bytes()
            ext = (Path(out) / 'ext.olx').read_bytes()
        self.assertEqual(mixed[:5], b'OLX1\x04')
        self.assertEqual(mixed.count(b'usbjiekou\0'), 1)
        self.assertIn('USB接口'.encode(), mixed)
        self.assertIn('AI助手'.encode(), mixed)
        self.assertNotIn('T恤'.encode(), mixed)
        posting = b'mei wen ti\0' + struct.pack('<I', 8) + '没问题'.encode()
        self.assertEqual(ext, struct.pack('<4sBIII', b'OLX1', 0, 1, 0, len(posting)) + posting)


class BasicCjk(unittest.TestCase):
    def test_complete_tiers(self):
        # Synthetic body exercises the range, not pronunciation accuracy.
        source = '\n'.join(f'U+{i:04X}: yī' for i in range(0x4e00, 0x9fff))
        with self.assertRaisesRegex(ValueError, 'missing 1 readings: 鿿'):
            compile_cjk(source, [])
        rows = compile_cjk(source, [('一', 'yi', 300)], '鿿\txìng').decode().splitlines()
        self.assertEqual([row[0] for row in rows], list(map(chr, range(0x4e00, 0xa000))))
        self.assertEqual(rows[0], '一\tyi\t300')
        self.assertEqual(rows[-1], '鿿\txing\t1')

    def test_invalid_supplement(self):
        for row in ['鿿\t', '鿿\txing4', 'A\ta']:
            with self.assertRaises(ValueError):
                compile_cjk('', [], row)


if __name__ == '__main__':
    unittest.main()
