"""Offline mobile generation and platform staging contracts."""
import hashlib
import json
from pathlib import Path
import runpy
import struct
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import MagicMock, patch

HERE = Path(__file__).resolve().parent
BUILDER = runpy.run_path(str(HERE / 'build-mobile-ime-olx.py'))
generate = BUILDER['generate']


class MobileOlx(unittest.TestCase):
    def inputs(self, directory):
        lock = {}
        for name in ('base', 'characters', 'english'):
            rows = 'hello\thello\t4\n' if name == 'english' else '你好\tni hao\t8\n你好\tni  hao\t3\n坏\tbad4\t1\n'
            data = ('# Original contributor\n---\nname: fixture\n...\n' + rows).encode()
            (directory / (name + '.yaml')).write_bytes(data)
            kind = 'english' if name == 'english' else 'pinyin'
            lock[name] = [kind, 'GPL-3.0', 'fixture/' + name, hashlib.sha256(data).hexdigest()]
        return lock

    def test_documented_environment_source_path_is_path(self):
        source = '/tmp/documented-ime-sources'
        with patch.dict(generate.__globals__['os'].environ,
                        {'OPENLESS_IME_OLX_SOURCE_DIR': source}), patch.dict(
                            BUILDER['main'].__globals__, {'generate': MagicMock()}), patch.object(
                                sys, 'argv', ['build-mobile-ime-olx.py', '--output', '/tmp/output']):
            generate_mock = BUILDER['main'].__globals__['generate']
            BUILDER['main']()
        generate_mock.assert_called_once_with(Path('/tmp/output'), Path(source))

    def test_deterministic_pack_generation(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            lock = self.inputs(root)
            out = root / 'output'
            out.mkdir()
            (out / 'existing-license').write_text('retain')
            with patch.dict(generate.__globals__['COMPILER']['SOURCES'], lock), patch(
                    'urllib.request.urlopen', side_effect=AssertionError('network forbidden')):
                generate(out, root)
                first = {p.name: p.read_bytes() for p in out.iterdir()}
                generate(out, root)
                self.assertEqual(first, {p.name: p.read_bytes() for p in out.iterdir()})
            posting = b'ni hao\0' + struct.pack('<I', 8) + '你好'.encode()
            self.assertEqual(first['base.olx'], struct.pack('<4sBIII', b'OLX1', 0, 1, 0, len(posting)) + posting)
            self.assertEqual(first['english.olx'][:5], b'OLX1\x01')
            self.assertEqual(sorted(n for n in first if n.endswith('.olx')),
                             ['base.olx', 'characters.olx', 'english.olx'])
            self.assertEqual(json.loads(first['manifest.json']), sorted(set(first) - {'manifest.json'}))
            self.assertEqual(first['native-source-base.yaml'], (root / 'base.yaml').read_bytes())
            self.assertIn(b'GNU GENERAL PUBLIC LICENSE', first['native-olx-RIME-LICENSE'])
            self.assertIn(b'GPL', first['native-olx-NOTICE.md'])
            hashes = json.loads(first['native-olx-sources.json'])
            self.assertEqual(hashes['base']['output_sha256'], hashlib.sha256(first['base.olx']).hexdigest())

    def test_generated_manifest_matches_real_loader_schema(self):
        # Compile the actual loader's Serde schema and entry validation in isolation.
        # This avoids building the application or provisioning a dictionary corpus.
        source = (HERE.parent / 'crates/openless-core/src/ime_host_bridge.rs').read_text()
        loader = source.split('pub(crate) fn load_native_ime_assets(', 1)[1]
        schema = loader[loader.index('        #[derive(Deserialize)]'):
                        loader.index('        let mut packs = Vec::new();')]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            lock = self.inputs(root)
            out = root / 'output'
            with patch.dict(generate.__globals__['COMPILER']['SOURCES'], lock):
                generate(out, root)
            runtime = json.loads((out / 'native-olx-sources.json').read_text())
            provenance = json.loads((out / 'native-olx-provenance.json').read_text())
            self.assertEqual(set(runtime), {'base', 'characters', 'english'})
            for name, row in runtime.items():
                self.assertEqual(set(row), {'output_sha256'})
                self.assertEqual(row['output_sha256'], hashlib.sha256(
                    (out / (name + '.olx')).read_bytes()).hexdigest())
                self.assertEqual(provenance[name], {
                    'source': lock[name][2], 'sha256': lock[name][3],
                    'output_sha256': row['output_sha256'], 'license': 'GPL-3.0'})
            project = root / 'schema'
            (project / 'src').mkdir(parents=True)
            (project / 'Cargo.toml').write_text(
                '[package]\nname="mobile-olx-schema-test"\nversion="0.0.0"\nedition="2021"\n'
                '[dependencies]\nserde={version="1",features=["derive"]}\nserde_json="1"\n')
            # Only the filesystem adapter is substituted. Serde attributes and validation
            # below are copied verbatim from the production loader on every test run.
            (project / 'src/main.rs').write_text(
                'use serde::Deserialize; use std::collections::BTreeMap;\n'
                'mod fs_ops { pub use std::fs::read; }\n'
                'fn validate(manifest_path: &std::path::Path) -> std::io::Result<()> {\n'
                'let invalid = || std::io::Error::new(std::io::ErrorKind::InvalidData, "manifest");\n'
                + schema + '\nassert!(manifest.values().all(|s| s.output_sha256.len() == 64)); Ok(()) }\n'
                'fn main() { let p = std::path::PathBuf::from(std::env::args().nth(1).unwrap());'
                'assert!(validate(&p.join("native-olx-sources.json")).is_ok());'
                'assert!(validate(&p.join("native-olx-provenance.json")).is_err()); }\n')
            subprocess.run(['cargo', 'run', '--offline', '--quiet', '--manifest-path',
                            str(project / 'Cargo.toml'), '--target-dir', str(project / 'target'),
                            '--', str(out)], check=True)

    def test_corrupt_or_missing_input_writes_nothing(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            lock = self.inputs(root)
            out = root / 'output'
            with patch.dict(generate.__globals__['COMPILER']['SOURCES'], lock):
                (root / 'english.yaml').write_text('corrupt')
                with self.assertRaisesRegex(ValueError, 'english: source digest mismatch'):
                    generate(out, root)
                (root / 'english.yaml').unlink()
                with self.assertRaises(FileNotFoundError):
                    generate(out, root)
            self.assertFalse(out.exists())

    def test_unapproved_stale_pack_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            (out / 'hot.olx').write_bytes(b'stale')
            with self.assertRaisesRegex(ValueError, 'Unapproved OLX packs'):
                generate(out)
            self.assertEqual([p.name for p in out.iterdir()], ['hot.olx'])

    def test_cache_reuse_is_verified(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            lock = self.inputs(root)
            cache = root / 'cache'
            for name, row in lock.items():
                dest = cache / row[3] / generate.__globals__['CACHE_NAMES'][name]
                dest.parent.mkdir(parents=True, exist_ok=True)
                dest.write_bytes((root / (name + '.yaml')).read_bytes())
            with patch.dict(generate.__globals__['COMPILER']['SOURCES'], lock):
                generate(root / 'out', cache=cache)
                dest.write_text('corrupt')
                with self.assertRaises(ValueError):
                    generate(root / 'out', cache=cache)

    def test_platform_staging_and_private_directory_contract(self):
        rime = runpy.run_path(str(HERE / 'build-mobile-rime.py'))
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            app = root / 'app'
            main = app / 'src-tauri/gen/android/app/src/main'
            main.mkdir(parents=True)
            data = root / 'data'
            data.mkdir()
            library = root / 'libopenless_rime.so'
            library.touch()
            stl = root / 'ndk/toolchains/llvm/prebuilt/host/sysroot/usr/lib/aarch64-linux-android/libc++_shared.so'
            stl.parent.mkdir(parents=True)
            stl.touch()
            from argparse import Namespace
            stage = rime['stage_android_rime']
            with patch.dict(stage.__globals__, APP=app), patch('shutil.which', return_value=None), patch.dict(
                    stage.__globals__, run=lambda *args: self.assertEqual(
                        list(args)[1:], [app / 'scripts/build-mobile-ime-olx.py', '--output', main / 'assets/rime'])):
                stage(Namespace(abi='arm64-v8a', ndk=root / 'ndk'), root, library, data)
        mobile = HERE.parents[1]
        harmony = (mobile / 'harmony/scripts/build-harmony-frontend.sh').read_text()
        self.assertIn("mobile_ime.parent / 'scripts/build-mobile-ime-olx.py'", harmony)
        self.assertIn("'--output', str(target / 'entry/src/main/resources/rawfile/rime')", harmony)
        for path in (mobile / 'android/kotlin/OpenLessRime.kt',
                     mobile / 'harmony/entry/src/main/ets/inputmethod/RimeClient.ets'):
            self.assertIn('rime-shared-1.17.0-ice-da1fbe60-v1', path.read_text())


if __name__ == '__main__':
    unittest.main()
