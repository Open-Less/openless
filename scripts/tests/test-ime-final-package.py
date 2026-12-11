#!/usr/bin/env python3
"""Hermetic final-package gate regression tests; generated ABI fixture is not an engine."""
import copy
import hashlib
import importlib.util
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
import zipfile

spec = importlib.util.spec_from_file_location('gate', Path(__file__).resolve().parents[1] / 'check-ime-final-package.py')
gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gate)


class PackageGate(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        (self.root / 'assets/rime').mkdir(parents=True)
        (self.root / 'assets/rime/test.schema.yaml').write_text('schema: authored gate fixture\n')
        subprocess.run(['cc', '-shared', '-fPIC', '-x', 'c', '-', '-o', str(self.root/'libhost.so')],
                       input='\n'.join(f'void {name}(void){{}}' for name in gate.EXPORTS), text=True, check=True)
        self.cap = {'protocol': 1, 'compatible': True, 'missing': [], 'core_revision':'abc',
                    'core_source_id':'f'*16, 'core_dirty':False, 'rime':{'available':True,
                    'revision':'1.17.0', 'schema':'openless_pinyin_exact',
                    'candidate_query':'librime-1.17.0-cxx-span-v1', 'resource_digest':'sha1:'+'a'*40}}
        requirements = {k: self.cap[k] for k in ('protocol','core_revision','core_source_id','core_dirty')}
        requirements.update({'rime.'+k:v for k,v in self.cap['rime'].items()})
        self.manifest = {'format':1, 'requirements':requirements, 'files':{
            p.relative_to(self.root).as_posix():{'sha256':hashlib.sha256(p.read_bytes()).hexdigest()}
            for p in self.root.rglob('*') if p.is_file()}}

    def test_directory_and_final_archive(self):
        self.assertEqual(gate.check(self.root, self.manifest, self.cap), 2)
        archive = self.root/'final.apk'
        with zipfile.ZipFile(archive, 'w') as z:
            for name in self.manifest['files']:
                z.write(self.root/name, name)
        self.assertEqual(gate.check(archive, self.manifest, self.cap), 2)

    def test_resource_tamper(self):
        (self.root/'assets/rime/test.schema.yaml').write_text('wrong')
        with self.assertRaises(AssertionError): gate.check(self.root,self.manifest,self.cap)

    def test_missing_or_extra_native_file(self):
        (self.root/'extra.so').write_bytes(b'bad')
        with self.assertRaises(AssertionError): gate.check(self.root,self.manifest,self.cap)

    def test_protocol_revision_schema_and_digest_mismatch(self):
        for key in ('protocol','core_source_id','rime.revision','rime.schema','rime.resource_digest'):
            cap = copy.deepcopy(self.cap)
            target = cap
            parts = key.split('.')
            for part in parts[:-1]: target = target[part]
            target[parts[-1]] = 'mismatch'
            with self.subTest(key=key), self.assertRaises(AssertionError):
                gate.check(self.root,self.manifest,cap)

    def test_epoch_not_content_hash(self):
        self.manifest['requirements']['rime.resource_digest'] = 'native-deployment-epoch:42'
        with self.assertRaises(AssertionError): gate.check(self.root,self.manifest,self.cap)

    def test_missing_abi(self):
        subprocess.run(['cc','-shared','-fPIC','-x','c','-','-o',str(self.root/'libhost.so')],
                       input='void wrong(void){}',text=True,check=True)
        self.manifest['files']['libhost.so']['sha256'] = hashlib.sha256((self.root/'libhost.so').read_bytes()).hexdigest()
        with self.assertRaises(AssertionError): gate.check(self.root,self.manifest,self.cap)


if __name__ == '__main__':
    unittest.main()
