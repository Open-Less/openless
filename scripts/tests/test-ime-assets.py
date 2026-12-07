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

    def test_optional_model_is_removed_without_opt_in_and_not_fetched(self):
        with tempfile.TemporaryDirectory() as root:
            out = Path(root)
            source = out / 'fixture'
            source.write_text('fixture')
            model = out / 'wanxiang-lts-zh-hans.gram'
            model.write_text('previous opt in')
            with patch.object(assets, 'fetch', return_value=source) as fetch:
                assets.stage_upstreams(out)
                self.assertFalse(model.exists())
                self.assertFalse(any(c.args[0].startswith('wanxiang') for c in fetch.call_args_list))
                assets.stage_upstreams(out, wanxiang=True)
                self.assertEqual(model.read_text(), 'fixture')
                for name in ['wanxiang-LICENSE', 'wanxiang-LICENSE-SCOPE.md', 'wanxiang-NOTICE.md',
                             'rime-emoji-LICENSE', 'rime-double-pinyin-LICENSE']:
                    self.assertTrue((out / name).is_file())

    def test_checkout_output_rejected_before_download(self):
        with patch.object(assets, 'fetch') as fetch:
            for stage in [assets.stage_wubi, assets.generate_lexicon, assets.stage_upstreams]:
                with self.assertRaisesRegex(ValueError, 'outside the Git checkout'):
                    stage(assets.APP / 'never-create')
            fetch.assert_not_called()

    def test_octagram_archive_digest_checked_on_download_and_cache(self):
        import tarfile
        spec = importlib.util.spec_from_file_location('builder', assets.APP / 'scripts/build-mobile-rime.py')
        builder = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(builder)
        content = io.BytesIO()
        with tarfile.open(fileobj=content, mode='w:gz') as archive:
            member = tarfile.TarInfo('fixture/CMakeLists.txt')
            member.size = 7
            archive.addfile(member, io.BytesIO(b'fixture'))
        payload = content.getvalue()
        digest = hashlib.sha256(payload).hexdigest()
        with tempfile.TemporaryDirectory() as root, patch.object(builder, 'CACHE', Path(root)), patch.dict(builder.ARCHIVE_SHA256, {'fixture': digest}):
            with patch.object(builder.urllib.request, 'urlopen', return_value=io.BytesIO(payload)):
                source = builder.fetch('fixture', 'https://example.invalid/pinned.tar.gz')
                self.assertEqual((source / 'CMakeLists.txt').read_text(), 'fixture')
            (Path(root) / 'downloads/fixture.tar.gz').write_bytes(b'tampered')
            with self.assertRaisesRegex(RuntimeError, 'SHA-256 mismatch'):
                builder.fetch('fixture', 'https://example.invalid/pinned.tar.gz')

    def test_android_restage_cannot_retain_previous_optional_model(self):
        from types import SimpleNamespace
        spec = importlib.util.spec_from_file_location('builder', assets.APP / 'scripts/build-mobile-rime.py')
        builder = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(builder)
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            app = root / 'app'
            destination = app / 'src-tauri/gen/android/app/src/main'
            destination.mkdir(parents=True)
            ndk = root / 'ndk'
            stl = ndk / 'toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/lib/aarch64-linux-android/libc++_shared.so'
            stl.parent.mkdir(parents=True)
            stl.write_bytes(b'fixture')
            library = root / 'libopenless_rime.so'
            library.write_bytes(b'fixture')
            data = root / 'data'
            data.mkdir()
            model = data / 'wanxiang-lts-zh-hans.gram'
            model.write_bytes(b'synthetic optional asset')
            opts = SimpleNamespace(abi='arm64-v8a', ndk=str(ndk))
            with patch.object(builder, 'APP', app), patch.object(builder.shutil, 'which', return_value=None):
                builder.stage_android_rime(opts, root, library, data)
                self.assertTrue((destination / 'assets/rime' / model.name).is_file())
                model.unlink()
                builder.stage_android_rime(opts, root, library, data)
                self.assertFalse((destination / 'assets/rime' / model.name).exists())

    def test_every_mobile_build_archive_has_a_sha256_pin(self):
        import re
        spec = importlib.util.spec_from_file_location('builder', assets.APP / 'scripts/build-mobile-rime.py')
        builder = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(builder)
        expected = {name + '-' + ref for name, (_, ref) in builder.SOURCES.items()} | {'boost-1.85.0'}
        self.assertEqual(set(builder.ARCHIVE_SHA256), expected)
        for digest in builder.ARCHIVE_SHA256.values():
            self.assertTrue(re.fullmatch('[a-f0-9]{64}', digest))

    def test_all_urls_have_immutable_commits_and_sha256(self):
        import re
        for source, digest in assets.SOURCES.values():
            if source.startswith('https://'):
                self.assertEqual(source, 'https://github.com/amzxyz/rime-wanxiang-data/releases/download/LTS/wanxiang-lts-zh-hans.gram')
            else:
                self.assertTrue(re.fullmatch(r'[^/]+/[^/]+/[0-9a-f]{40}/.+', source))
            self.assertTrue(re.fullmatch(r'[0-9a-f]{64}', digest))


if __name__ == '__main__':
    unittest.main()
