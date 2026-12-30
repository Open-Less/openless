#!/usr/bin/env python3
"""Real pinned engine consumption/identity test, no selection replay in production.
IME_NATIVE_RIME_LIBRARY points at rime_engine.cpp + test shutdown helper linked to 1.17.0.
Self-authored CC0 tiny dictionary is a real-engine smoke gate, not release quality evidence.
"""
import ctypes
import hashlib
import json
import os
from pathlib import Path
import tempfile
import unittest


class NativeConsumption(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.lib = ctypes.CDLL(os.environ['IME_NATIVE_RIME_LIBRARY'])
        cls.lib.openless_rime_request.argtypes = [ctypes.c_char_p] * 3
        cls.lib.openless_rime_request.restype = ctypes.c_void_p
        cls.lib.openless_rime_free.argtypes = [ctypes.c_void_p]
        acquire_type = ctypes.CFUNCTYPE(ctypes.c_void_p, ctypes.c_uint64, ctypes.c_size_t, ctypes.c_void_p)
        release_type = ctypes.CFUNCTYPE(None, ctypes.c_void_p)
        identity_type = ctypes.CFUNCTYPE(None, ctypes.c_char_p)
        cls.acquire = acquire_type(lambda *_: 1)
        cls.release = release_type(lambda _: None)
        cls.observations = []
        cls.identity = identity_type(lambda value: cls.observations.append(json.loads(value)))
        cls.lib.openless_rime_bind_resources.argtypes = [acquire_type, release_type]
        cls.lib.openless_rime_bind_resources(cls.acquire, cls.release)
        cls.lib.openless_rime_bind_identity.argtypes = [identity_type]
        cls.lib.openless_rime_bind_identity(cls.identity)
        cls.temp = tempfile.TemporaryDirectory(prefix='ime-native-test-')
        cls.user = Path(cls.temp.name)
        cls.data = Path(__file__).resolve().parent/'ime-replay-data'
        cls.call('initialize', str(cls.data), str(cls.user))
        cls.main = cls.call('create')['session']
        cls.exact = cls.call('create_exact')['session']

    @classmethod
    def tearDownClass(cls):
        for session in (cls.main, cls.exact): cls.call('destroy', session)
        cls.lib.openless_rime_test_shutdown()
        cls.temp.cleanup()

    @classmethod
    def call(cls, op, session='', arg='', ok=True):
        ptr = cls.lib.openless_rime_request(*[v.encode() for v in (op,session,arg)])
        assert ptr
        try: value = json.loads(ctypes.string_at(ptr))
        finally: cls.lib.openless_rime_free(ptr)
        assert value['ok'] is ok, value
        return value

    def test_full_and_partial_real_spans_and_session_isolation(self):
        self.call('key', self.main, str(ord('n')))
        main_before = self.call('state', self.main)
        before = {p.name:hashlib.sha256(p.read_bytes()).hexdigest()
                  for p in self.user.rglob('*') if p.is_file() and '.userdb' in str(p)}
        state = self.call('decode_batch', self.exact, 'nihao')
        rows = state['structuredCandidates']
        self.assertTrue(any(r['text']=='你好' and r['consumeStart']==0 and r['consumeEnd']==5 and r['fullConsumption'] for r in rows))
        self.assertTrue(any(r['text']=='你' and r['consumeEnd']==2 and not r['fullConsumption'] for r in rows))
        for index,row in enumerate(rows):
            self.assertEqual(row['identity'],f'{self.exact}:{state["revision"]}:{index}')
            self.assertTrue(row['source'])
        self.assertEqual(self.call('state',self.main), main_before)
        self.assertEqual(self.call('state',self.exact)['revision'], state['revision'])
        after = {p.name:hashlib.sha256(p.read_bytes()).hexdigest()
                 for p in self.user.rglob('*') if p.is_file() and '.userdb' in str(p)}
        self.assertEqual(before, after)

    def test_continuous_append_matches_replay_and_only_processes_delta(self):
        self.lib.openless_rime_test_count_keys()
        self.lib.openless_rime_test_key_count.restype = ctypes.c_size_t
        self.call('decode_batch', self.exact, 'ni')
        self.assertEqual(self.lib.openless_rime_test_key_count(), 2)
        incremental = self.call('decode_append', self.exact, 'ni\nnihao')
        self.assertEqual(self.lib.openless_rime_test_key_count(), 5)
        replay = self.call('decode_batch', self.exact, 'nihao')
        def facts(value):
            return [(r['text'], r['index'], r['consumeStart'], r['consumeEnd'], r['source'])
                    for r in value['structuredCandidates']]
        self.assertEqual(facts(incremental), facts(replay))
        self.assertEqual(incremental['input'], replay['input'])
        # Wrong old input, middle edit, interrupted composition, or another session => replay.
        for previous, value, interrupt in [('ni', 'nihaoma', False), ('nihao', 'niha', False),
                                             ('nihao', 'nihaoma', True)]:
            self.call('decode_batch', self.exact, 'nihao')
            if interrupt: self.call('clear', self.exact)
            self.lib.openless_rime_test_count_keys()
            got = self.call('decode_append', self.exact, previous+'\n'+value)
            self.assertEqual(self.lib.openless_rime_test_key_count(), len(value))
            self.assertEqual(got['input'], value)
        other = self.call('create_exact')['session']
        try:
            self.lib.openless_rime_test_count_keys()
            self.call('decode_append', other, 'ni\nnihao')
            self.assertEqual(self.lib.openless_rime_test_key_count(), 5)
        finally: self.call('destroy', other)
        self.call('decode_batch', self.exact, 'ni')
        select_schema = self.lib.openless_rime_test_select_schema
        select_schema.argtypes = [ctypes.c_size_t, ctypes.c_char_p]
        self.assertTrue(select_schema(int(self.exact), b'openless_pinyin_private'))
        try:
            self.lib.openless_rime_test_count_keys()
            self.call('decode_append', self.exact, 'ni\nnihao')
            self.assertEqual(self.lib.openless_rime_test_key_count(), 5)
        finally: self.assertTrue(select_schema(int(self.exact), b'openless_pinyin_exact'))

    def test_stale_revision_rejected(self):
        old = self.call('decode_batch',self.exact,'nihao')
        self.call('decode_batch',self.exact,'shurufa')
        self.call('candidates',self.exact,f'0@{old["revision"]}',ok=False)
        self.call('select_absolute',self.exact,f'0@{old["revision"]}',ok=False)

    def test_light_key_and_read_keep_paging_and_ack_identity(self):
        s = self.call('create')['session']
        try:
            for letter in 'niha':
                light = self.call('key_light', s, str(ord(letter)))
                self.assertNotIn('candidates', light)
            page = self.call('key', s, str(ord('o')))
            light = self.call('state_light', s)
            self.assertNotIn('structuredCandidates', light)
            self.assertEqual((light['revision'],light['caret']), (page['revision'],5))
            self.assertEqual(self.call('state', s),page)
            self.call('candidates',s,f'1@{light["revision"]-1}',ok=False)
            self.assertEqual(self.call('candidates',s,f'1@{light["revision"]}')['candidateOffset'],1)
            row = page['structuredCandidates'][0]
            self.assertEqual(self.call('select_absolute',s,f'{row["index"]}@{row["revision"]}')['commit'],row['text'])
            self.assertEqual(self.call('ack',s)['commit'],'')
            self.assertEqual(self.call('ack',s)['commit'],'')
        finally:
            self.call('destroy',s)

    def test_identity_matches_actual_content_and_trusted_sink(self):
        identity = self.call('identity')['rime']
        self.assertEqual(identity,self.observations[-1])
        self.assertEqual(identity['revision'],'1.17.0')
        self.assertTrue(identity['available'])
        self.assertEqual(identity['schema'],'openless_pinyin_exact')
        files = {}
        for prefix,root in [('shared/',self.data),('build/',self.user/'build')]:
            for p in root.rglob('*'):
                if p.is_file() and (p.suffix in ('.bin','.gram') or
                    (prefix=='shared/' and '.schema.yaml' in p.name and p.parent.name!='build')):
                    files[prefix+p.relative_to(root).as_posix()] = p
        files['schema/openless_pinyin_exact.schema.yaml'] = self.user/'openless_pinyin_exact.schema.yaml'
        digest = hashlib.sha1()
        for name,path in sorted(files.items()):
            content = path.read_bytes()
            digest.update(name.encode()+b'\0'+len(content).to_bytes(8,'little')+hashlib.sha1(content).hexdigest().encode('ascii'))
        self.assertEqual(identity['resource_digest'],'sha1:'+digest.hexdigest())


if __name__ == '__main__':
    unittest.main()
