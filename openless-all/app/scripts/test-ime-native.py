"""Offline compiler contract tests; no upstream downloads or generated files."""
import runpy
import unittest
from pathlib import Path

compile_cjk = runpy.run_path(str(Path(__file__).with_name('ime-native.py')))['compile_cjk']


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
