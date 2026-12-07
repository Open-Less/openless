#!/usr/bin/env python3
"""Offline download-integrity and staging tests; only tiny inline dictionaries."""
import hashlib
import importlib.util
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import io

spec = importlib.util.spec_from_file_location('ime_assets', Path(__file__).resolve().parents[2] / 'openless-all/app/scripts/ime-assets.py')
assets = importlib.util.module_from_spec(spec)
spec.loader.exec_module(assets)


class AssetsTest(unittest.TestCase):
    def test_verified_download_and_cache_fail_closed(self):
        fixture = '---\nname: fixture\n...\n一\tggll\t1\n'.encode('utf-8')
        digest = hashlib.sha256(fixture).hexdigest()
        with tempfile.TemporaryDirectory() as root, patch.object(assets, 'CACHE', Path(root)), patch.dict(assets.SOURCES, {'fixture': ('example/repo/' + '1' * 40 + '/fixture', digest)}):
            with patch.object(assets.urllib.request, 'urlopen', return_value=io.BytesIO(fixture)) as download:
                path = assets.fetch('fixture')
                self.assertEqual(path.read_bytes(), fixture)
                self.assertEqual(assets.fetch('fixture'), path)
                download.assert_called_once()
                self.assertIn('1' * 40, download.call_args.args[0])
            path.write_bytes(b'tampered')
            with patch.object(assets.urllib.request, 'urlopen') as download:
                with self.assertRaisesRegex(RuntimeError, 'Corrupt cached'):
                    assets.fetch('fixture')
                download.assert_not_called()
            path.unlink()
            with patch.object(assets.urllib.request, 'urlopen', return_value=io.BytesIO(b'wrong')):
                with self.assertRaisesRegex(RuntimeError, 'SHA-256 mismatch'):
                    assets.fetch('fixture')
            self.assertFalse(path.exists())
            self.assertEqual(list(path.parent.iterdir()), [])

    def test_wubi_stages_only_verified_sources(self):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            source = root / 'tiny.yaml'
            source.write_text('---\nname: fixture\n...\n一\tggll\t1\n', encoding='utf-8')
            with patch.object(assets, 'fetch', return_value=source) as fetch:
                assets.stage_wubi(root / 'out')
                self.assertEqual([call.args[0] for call in fetch.call_args_list], ['wubi86.dict.yaml', 'wubi98.dict.yaml', 'GPL-3.0.txt'])
                self.assertEqual((root / 'out/wubi86.dict.yaml').read_bytes(), source.read_bytes())

    def test_all_urls_have_immutable_commits_and_sha256(self):
        import re
        for source, digest in assets.SOURCES.values():
            self.assertTrue(re.fullmatch(r'[^/]+/[^/]+/[0-9a-f]{40}/.+', source))
            self.assertTrue(re.fullmatch(r'[0-9a-f]{64}', digest))


if __name__ == '__main__':
    unittest.main()
