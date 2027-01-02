#!/usr/bin/env python3
"""Stage cache hashes cover the complete artifact set, not just sentinel files."""
import importlib.util
from pathlib import Path
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[2] / 'openless-all/app/scripts/build-mobile-rime.py'
spec = importlib.util.spec_from_file_location('mobile_rime', SCRIPT)
rime = importlib.util.module_from_spec(spec)
spec.loader.exec_module(rime)


class StageCacheTest(unittest.TestCase):
    def test_complete_artifact_integrity(self):
        files = ['libopenless_rime.so', 'upstream-cache-key', 'data/manifest.json',
                 'data/base.dict.yaml', 'data/predict.db', 'data/model.gram',
                 'data/licenses/LICENSE', 'data/zh.tsv']
        for victim in files:
            for mutation in ('tamper', 'missing', 'extra'):
                with self.subTest(victim=victim, mutation=mutation), tempfile.TemporaryDirectory() as tmp:
                    cache = Path(tmp)
                    for name in files:
                        path = cache / name
                        path.parent.mkdir(parents=True, exist_ok=True)
                        path.write_bytes(name.encode())
                    rime.write_stage_cache_inventory(cache)
                    self.assertTrue(rime.valid_stage_cache(cache))
                    path = cache / victim
                    if mutation == 'tamper':
                        path.write_bytes(b'corrupted')
                    elif mutation == 'missing':
                        path.unlink()
                    else:
                        path.with_name(path.name + '.extra').write_bytes(b'extra')
                    self.assertFalse(rime.valid_stage_cache(cache))

    def test_missing_malformed_inventory_and_links(self):
        with tempfile.TemporaryDirectory() as tmp:
            cache = Path(tmp)
            (cache / 'libopenless_rime.so').write_bytes(b'library')
            self.assertFalse(rime.valid_stage_cache(cache))
            (cache / 'artifact-sha256.json').write_text('{')
            self.assertFalse(rime.valid_stage_cache(cache))
            rime.write_stage_cache_inventory(cache)
            (cache / 'extra').symlink_to(cache / 'libopenless_rime.so')
            self.assertFalse(rime.valid_stage_cache(cache))


if __name__ == '__main__':
    unittest.main()
