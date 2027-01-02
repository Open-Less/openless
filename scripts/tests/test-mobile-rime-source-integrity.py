#!/usr/bin/env python3
"""Fault injection against the production source-cache fetcher (no network)."""
import hashlib
import importlib.util
import io
from pathlib import Path
import tarfile
import tempfile
import shutil
import unittest

SCRIPT = Path(__file__).resolve().parents[2] / 'openless-all/app/scripts/build-mobile-rime.py'
spec = importlib.util.spec_from_file_location('mobile_rime', SCRIPT)
rime = importlib.util.module_from_spec(spec)
spec.loader.exec_module(rime)


class IntegrityTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        rime.CACHE = Path(self.temp.name)
        self.name = 'fixture'
        self.archive = rime.CACHE / 'downloads/fixture.tar.gz'
        self.archive.parent.mkdir()
        self.make_archive({'root/CMakeLists.txt': b'original', 'root/src/code.cc': b'trusted'})
        rime.REQUIRED_FILES[self.name] = ('CMakeLists.txt',)

    def make_archive(self, entries):
        with tarfile.open(self.archive, 'w:gz') as tar:
            for name, data in entries.items():
                entry = tarfile.TarInfo(name)
                entry.size = len(data)
                tar.addfile(entry, io.BytesIO(data))
        rime.ARCHIVE_SHA256[self.name] = hashlib.sha256(self.archive.read_bytes()).hexdigest()

    def fetch(self):
        return rime.fetch(self.name, 'network-must-not-be-used')

    def test_modified_missing_added_and_symlink_are_not_reused(self):
        dest = self.fetch()
        for fault in ['modified', 'missing', 'added', 'symlink']:
            code = dest / 'src/code.cc'
            if fault == 'modified':
                code.write_bytes(b'poison')
            elif fault == 'missing':
                code.unlink()
            elif fault == 'added':
                (dest / 'injected.cmake').write_bytes(b'poison')
            else:
                code.unlink()
                code.symlink_to('/etc/passwd')
            self.assertEqual(dest, self.fetch())
            self.assertEqual(code.read_bytes(), b'trusted')
            self.assertFalse(code.is_symlink())
            self.assertFalse((dest / 'injected.cmake').exists())
        # An unchanged tree is reused without replacing it.
        inode = dest.stat().st_ino
        self.assertEqual(self.fetch().stat().st_ino, inode)

    def test_deterministic_patch_does_not_mutate_verified_cache(self):
        self.make_archive({'root/CMakeLists.txt': b'original',
                           'root/src/octagram.cc': b'  return new Octagram(config, this);\n'})
        verified = self.fetch()
        working = rime.CACHE / 'working'
        shutil.copytree(verified, working)
        rime.patch_octagram(working)
        first = (working / 'src/octagram.cc').read_bytes()
        rime.patch_octagram(working)
        self.assertEqual(first, (working / 'src/octagram.cc').read_bytes())
        self.assertTrue(rime.source_matches_archive(verified, self.archive))
        self.assertFalse(rime.source_matches_archive(working, self.archive))

    def test_correct_tree_does_not_bypass_archive_digest(self):
        self.fetch()
        self.archive.write_bytes(b'corrupt')
        with self.assertRaisesRegex(RuntimeError, 'SHA-256 mismatch'):
            self.fetch()

    def test_verified_archive_cannot_escape_or_supply_special_files(self):
        self.make_archive({'root/../../escaped': b'attack'})
        with self.assertRaisesRegex(RuntimeError, 'Unsafe archive path'):
            self.fetch()
        self.assertFalse((rime.CACHE / 'escaped').exists())
        with tarfile.open(self.archive, 'w:gz') as tar:
            entry = tarfile.TarInfo('root/link')
            entry.type = tarfile.SYMTYPE
            entry.linkname = '/etc/passwd'
            tar.addfile(entry)
        rime.ARCHIVE_SHA256[self.name] = hashlib.sha256(self.archive.read_bytes()).hexdigest()
        with self.assertRaisesRegex(RuntimeError, 'Unsafe archive'):
            self.fetch()


if __name__ == '__main__':
    unittest.main()
