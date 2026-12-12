#!/usr/bin/env python3
"""Real Core C ABI + actual native Rime decoder; only the editor is injected.
Requires host-built libraries, public Rime data, and a disposable user directory.
Never point IME_PRO_RIME_USER at a personal Rime profile.
"""
import atexit
import ctypes
import hashlib
import json
import os
from pathlib import Path

rime = ctypes.CDLL(os.environ['IME_PRO_RIME_LIBRARY'])
rime.openless_rime_request.argtypes = [ctypes.c_char_p] * 3
rime.openless_rime_request.restype = ctypes.c_void_p
rime.openless_rime_free.argtypes = [ctypes.c_void_p]
rime.openless_rime_free.restype = None
core = ctypes.CDLL(os.environ['IME_HARMONY_LIVE_LIBRARY'])
core.openless_ime_actor_live_call.argtypes = [ctypes.c_char_p] * 3
core.openless_ime_actor_live_call.restype = ctypes.c_void_p
core.openless_free.argtypes = [ctypes.c_void_p]
core.openless_free.restype = None
# Production engine now pins actual native resources in the SAME Core Registry as lifecycle trim.
rime.openless_rime_bind_resources.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
rime.openless_rime_bind_resources.restype = None
rime.openless_rime_bind_resources(core.openless_ime_rime_acquire, core.openless_ime_rime_release)
rime.openless_rime_bind_identity.argtypes = [ctypes.c_void_p]
rime.openless_rime_bind_identity(core.openless_ime_rime_identity)

def call(lib, name, free, *args):
    ptr = getattr(lib, name)(*[s.encode() for s in args])
    assert ptr, 'null native reply'
    try:
        result = json.loads(ctypes.string_at(ptr))
    finally:
        getattr(lib, free)(ptr)
    assert result.get('ok', False), result.get('error', 'native failed')
    return result

def r(op, session='', arg=''):
    return call(rime, 'openless_rime_request', 'openless_rime_free', op, session, arg)

def native(op, handle='', payload=''):
    return call(core, 'openless_ime_actor_live_call', 'openless_free', op, handle, payload)

user = Path(os.environ['IME_PRO_RIME_USER'])
user.mkdir(parents=True, exist_ok=True)
# Deliberately install a legacy fuzzy patch. It must not affect create_exact.
patch = user / 'openless_pinyin_private.custom.yaml'
patch.write_text('patch:\n  speller/algebra:\n    - derive/^zh/z/\n')
r('initialize', os.environ['IME_PRO_RIME_DATA'], str(user))
rime.openless_rime_test_shutdown.argtypes=[]
rime.openless_rime_test_shutdown.restype=None
atexit.register(rime.openless_rime_test_shutdown)
legacy_prisms={p.name:hashlib.sha256(p.read_bytes()).digest() for p in (user/'build').glob('*.prism.bin') if p.name!='openless_pinyin_exact.prism.bin'}
exact = r('create_exact')['session']
assert (user/'build/openless_pinyin_exact.prism.bin').is_file()
for name,digest in legacy_prisms.items():
    assert hashlib.sha256((user/'build'/name).read_bytes()).digest()==digest, 'exact schema modified a legacy prism'

def decode(text):
    def replay():
        r('clear', exact)
        for char in text:
            if r('key', exact, str(ord(char))).get('commit'):
                return None
        return r('candidates', exact)
    initial = replay()
    valid = []
    for index, label in enumerate((initial or {}).get('candidates', [])[:16]):
        fresh = replay()
        if not fresh or fresh['candidates'][index] != label:
            continue
        selected = r('select_absolute', exact, f'{index}@{fresh["revision"]}')
        if selected.get('commit') == label and not selected.get('input'):
            valid.append(label)
    return valid

# The replay decoder above is an intentionally expensive TEST oracle, not a production adapter.
batch = r('decode_batch', exact, "ni'hao")
assert batch['structuredCandidates'], batch
assert not batch['commit'] and batch['input'] == "ni'hao"
for index, row in enumerate(batch['structuredCandidates']):
    assert row['text'] == batch['candidates'][index] and row['index'] == index
    assert row['revision'] == batch['revision']
    assert row['identity'] == f'{exact}:{batch["revision"]}:{index}' and row['source']
    assert row['consumeStart'] == 0 and 0 < row['consumeEnd'] <= len(batch['input'])
    assert row['fullConsumption'] == (row['consumeEnd'] == len(batch['input']))
assert len(batch['structuredCandidates']) <= 16
assert any(row['text'] == '你好' and row['fullConsumption'] for row in batch['structuredCandidates'])
assert any(not row['fullConsumption'] for row in batch['structuredCandidates']), 'partial span fixture absent'
assert r('state', exact)['revision'] == batch['revision'], 'coverage query mutated composition'
identity = r('identity')['rime']
assert identity['available'] and identity['revision'] == '1.17.0'
assert identity['schema'] == 'openless_pinyin_exact' and identity['resource_digest'].startswith('sha1:')
capabilities = native('capabilities')
assert capabilities['rime'] == identity, capabilities
# Independently reproduce the content hash from actual immutable deployed bytes.
digest_files = {}
for prefix, root in [('shared/', Path(os.environ['IME_PRO_RIME_DATA'])), ('build/', user/'build')]:
    for path in root.rglob('*'):
        if path.is_file() and (path.suffix in ('.bin', '.gram') or
                (prefix == 'shared/' and '.schema.yaml' in path.name and path.parent.name != 'build')):
            digest_files[prefix + path.relative_to(root).as_posix()] = path
digest_files['schema/openless_pinyin_exact.schema.yaml'] = user/'openless_pinyin_exact.schema.yaml'
hasher = hashlib.sha1()
for name, path in sorted(digest_files.items()):
    content = path.read_bytes()
    hasher.update(name.encode() + b'\x00' + len(content).to_bytes(8, 'little') + hashlib.sha1(content).hexdigest().encode('ascii'))
assert identity['resource_digest'] == 'sha1:' + hasher.hexdigest()
assert '你好' in decode("ni'hao"), 'explicit syllable boundary must decode full phrase'
assert '中' not in decode('zong'), 'legacy fuzzy patch leaked into exact schema'
assert '中' in decode('zhong'), 'strict decoder lost the exact spelling'
assert patch.read_text() == 'patch:\n  speller/algebra:\n    - derive/^zh/z/\n'

class Actor:
    def __init__(self, config):
        self.handle = native('create', payload=json.dumps({'dataset':'101', 'replica':'auto',
            'asset_dir':os.environ['IME_PRO_RIME_DATA']}))['handle']
        self.request = 0
        native('state', self.handle, json.dumps({'editor':'1','document_revision':'1',
            'selection':{'start':0,'end':0},'field':'normal','verified':True,
            'composing_region':False,'document':''}))
        self.send(command='enter_editor', editor='1', field='normal', allow_learning=False, target='verified')
        self.refresh('')
        self.send(command='configure_pro', config=config)
    def send(self, **body):
        self.request += 1
        response = json.loads(native('dispatch', self.handle, json.dumps({'version':1,
            'request':str(self.request),'command':body}))['response'])
        assert all(e['event'] != 'rejected' for e in response['events']), response
        return response['events']
    def refresh(self, raw):
        result = self.send(command='refresh_context', document_revision='1',
            selection={'start':0,'end':0}, composition=raw, before='', after='')
        return next(e for e in result if e['event']=='state')
    def candidates(self, raw):
        state = self.refresh(raw)
        planned = self.send(command='plan_pro', scope=state['scope'], input=raw, english=False)
        plan = next(e for e in planned if e['event']=='pro_planned')
        result = self.send(command='publish_pro', ticket=plan['ticket'],
            results=[decode(query) for query in plan['queries']],
            clock={'year':2026,'month':12,'day':5,'hour':9,'minute':7})
        return next(e['snapshot'] for e in result if e['event']=='state')
    def close(self):
        native('destroy', self.handle)

for scheme, code, national_code, thanks_code in [
        ('flypy','nihc','vsgo','xpxp'), ('natural','nihk','vsgo','xxxx'),
        ('microsoft','nihk','vsgo','xxxx'), ('sogou','nihk','vsgo','xxxx'),
        ('abc','nihk','asgo','xxxx'), ('pyjj','nihd','vygo','xmxm'),
        ('ziguang','nihd','aygo','xmxm')]:
    actor = Actor({'scheme':scheme,'emoji':True})
    try:
        snapshot = actor.candidates(code)
        labels = [c['text'] for c in snapshot['candidates']]
        assert labels[0]=='你好' and '👋' in labels, (scheme, labels)
        assert all(c['consume_end']==4 for c in snapshot['candidates'])
        national=actor.candidates(national_code)
        assert any(c['text']=='中国' and c['consume_end']==4 for c in national['candidates']), scheme
        thanks=actor.candidates(thanks_code)
        assert any(c['text']=='谢谢' and c['consume_end']==4 for c in thanks['candidates']), scheme
    finally:
        actor.close()
for penalty, present in [(800,True),(5000,False)]:
    actor = Actor({'fuzzy':1,'penalty':penalty})
    try:
        snapshot = actor.candidates('zong')
        labels = [c['text'] for c in snapshot['candidates']]
        assert labels and labels[0]!='中'
        assert ('中' in labels)==present, (penalty, labels)
    finally:
        actor.close()
actor = Actor({'templates':True,'snippets':[{'trigger':'addr','template':'地址 {date}'}]})
try:
    snapshot = actor.candidates('addr')
    row = snapshot['candidates'][0]
    assert row['text']=='地址 2026-12-05'
    actor.send(command='lock_and_commit', revision=snapshot['revision'], candidate=row['id'], learning=None)
    grant = native('take', actor.handle)['write']
    assert grant['text']==row['text'] and grant['consume_end']==4
finally:
    actor.close()
actor = Actor({'t9':True})
try:
    snapshot = actor.candidates('64426')
    assert any(c['text']=='你好' and c['consume_end']==5 for c in snapshot['candidates'])
    state = actor.refresh('64426')
    actor.send(command='select_t9', scope=state['scope'], input='64426', prefix='ni')
    snapshot = actor.candidates('64426')
    assert any(c['text']=='你好' for c in snapshot['candidates'])
finally:
    actor.close()
actor = Actor({'traditional':True})
try:
    snapshot = actor.candidates('hanyu')
    assert any(c['text']=='漢語' for c in snapshot['candidates'])
    actor.send(command='set_script', traditional=False)
    snapshot = actor.candidates('hanyu')
    assert any(c['text']=='汉语' for c in snapshot['candidates'])
finally:
    actor.close()
# Phase seventeen: real native lexicon -> geometry -> actual private Rime decode.
def points(word):
    centers = {}
    for letters, x, y in [('qwertyuiop', .05, .17), ('asdfghjkl', .10, .50), ('zxcvbnm', .20, .83)]:
        centers.update({char: {'x': x + i * .1, 'y': y} for i, char in enumerate(letters)})
    return [centers[c] for c in word]

actor = Actor({})
try:
    for english, words in [(True, ['hello', 'computer', 'keyboard', 'tomorrow', 'meeting']),
                           (False, ['nihao', 'jisuanji', 'zhongguo', 'shurufa', 'gongzuo'])]:
        for word in words:
            state = actor.refresh('')
            result = actor.send(command='native_glide_decode', scope=state['scope'], points=points(word), english=english, limit=6)
            spellings = [c['word'] for e in result if e['event']=='glide_decoded' for c in e['result']['candidates']]
            assert word in spellings, (word, spellings)
            if not english:
                decoded = decode(word)
                assert any(any('\u3400' <= c <= '\u9fff' for c in label) for label in decoded), (word, decoded)
    real_predictions = r('predict', '', '计算')['candidates'][:16]
    assert real_predictions, 'native predict.db must be loaded, not a fixture/fallback'
    native('state', actor.handle, json.dumps({'editor':'1','document_revision':'2','selection':{'start':2,'end':2},'field':'normal','verified':True,'composing_region':False,'document':'计算'}))
    state = next(e for e in actor.send(command='refresh_context', document_revision='2', selection={'start':2,'end':2}, composition='', before='计算', after='') if e['event']=='state')
    result = actor.send(command='predict_next', scope=state['scope'], dictionary=[{'left':'计算','next':text,'weight':1000-i} for i,text in enumerate(real_predictions)], limit=6)
    actual = [c['text'] for e in result if e['event']=='predicted' for c in e['candidates']]
    assert actual and actual[0] == real_predictions[0], (actual, real_predictions)
finally:
    actor.close()
# The OpenCC table expands far beyond the old twelve hand-written keywords.
if (Path(os.environ['IME_PRO_RIME_DATA']) / 'emoji_word.txt').is_file():
    actor = Actor({'emoji':True})
    try:
        snapshot = actor.candidates('konglong')
        labels = [c['text'] for c in snapshot['candidates']]
        assert labels[0] == '恐龙' and any(v in labels[1:] for v in ['🦕', '🦖']), labels
        state = actor.refresh('konglong')
        actor.send(command='enter_editor', editor='2', field='password', allow_learning=False, target='verified')
        denied = native('dispatch', actor.handle, json.dumps({'version':1, 'request':'9999',
            'command':{'command':'plan_pro', 'scope':state['scope'], 'input':'konglong', 'english':False}}))
        assert 'rejected' in denied['response']
    finally:
        actor.close()
if os.environ.get('IME_TEST_OCTAGRAM'):
    import math
    probe = rime.openless_rime_test_grammar_score
    probe.argtypes = [ctypes.c_char_p, ctypes.c_char_p]
    probe.restype = ctypes.c_double
    scores = [probe('中华人民'.encode(), word.encode()) for word in ['共和国', '咖啡']]
    schema = (user/'openless_pinyin_exact.schema.yaml').read_text()
    has_model = (Path(os.environ['IME_PRO_RIME_DATA'])/'wanxiang-lts-zh-hans.gram').is_file()
    if has_model:
        assert 'language: wanxiang-lts-zh-hans' in schema
        assert all(math.isfinite(v) for v in scores) and scores[0] > scores[1], scores
    else:
        assert 'grammar:' not in schema and all(math.isnan(v) for v in scores), scores
    labels = decode('wojin tianxiangqubeijing'.replace(' ', ''))
    assert labels and any(len(label) >= 7 for label in labels), labels
    print('Octagram actual DB:', 'loaded' if has_model else 'absent, frequency fallback', scores, labels[:3])
r('destroy', exact)
print('IME pro: real Rime + Core C ABI PASS (7 schemes, strict/fuzzy isolation, penalty, Emoji, dynamic snippet grant, T9 prefix, live script switch; phase17 10/10 native glide Top6 templates, 5/5 Chinese decode, actual predict.db -> Core ranking)')
